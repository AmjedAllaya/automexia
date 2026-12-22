//! Keep WSL running so `wsl` opens without waiting for a distribution to boot.
//!
//! WSL stops a distribution seconds after its last process exits. The next
//! `wsl` boots it again, and WSL waits for its init system to finish and then
//! for the person's login session before any shell can start. While `[wsl]
//! keep-warm` is on, one hidden `wsl.exe --exec cat` keeps the distribution
//! used in Automexia in the last two weeks, or else WSL's default one, and the
//! WSL VM it shares, running.
//!
//! A background warm-up process owns that anchor for the Windows session, so
//! WSL stays warm after Automexia closes and its next start finds WSL ready.
//! Automexia starts it as soon as it opens, the installer's sign-in entry
//! starts it at Windows sign-in for people who opened Automexia with keep-warm
//! on in the last two weeks, and a later use switches it to the distribution
//! used. It ends at sign-out, after `wsl --shutdown`, when keep-warm is
//! turned off, or, when a time after closing is chosen, that long after the
//! last Automexia closes. WSL then stops on its own; nothing here stops it. A
//! `wsl --shutdown` typed at an integrated PowerShell prompt ends it, and
//! Automexia's own anchor, before the command runs, and nothing warms WSL again
//! until its next use in Automexia. See [`background`]. When it cannot start,
//! Automexia keeps WSL warm itself while it runs.
//!
//! Three small records are persisted in Automexia's private state directory: the
//! last WSL use (a format line, a time and a distribution name), the last time
//! Automexia opened with keep-warm on, and the time after closing chosen in
//! Settings. In Automexia, all work runs on one bounded worker, never on input,
//! PTY, resize, render or startup paths.
// Only Windows launches WSL. Other hosts build the records and the anchor
// lifecycle for tests.
#![cfg_attr(not(windows), allow(dead_code))]

use super::valid_distribution_name;
use crate::automexia::private_fs;
use crate::automexia::wsl_resources::after_close::AfterClose;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
mod background;

#[cfg(windows)]
pub use background::dispatch as dispatch_warm_up;
#[cfg(windows)]
pub use service::{
    after_close_choice, choose_after_close, finish_shutdown, note_used, release_for_stop,
    request_shutdown, set_configured_after_close, set_enabled, start,
};

/// The argument that starts the background warm-up in `automexia.exe`.
pub const WARM_UP_FLAG: &str = "--automexia-wsl-warm-up";

const RECORD_FORMAT: &str = "automexia-wsl-keep-warm-v1";
const RECORD_FILE: &str = "wsl-keep-warm-v1";
const RECORD_LIMIT: usize = 192;
const OPENED_FORMAT: &str = "automexia-wsl-opened-v1";
const OPENED_FILE: &str = "wsl-opened-v1";
const OPENED_LIMIT: usize = 64;
const AFTER_CLOSE_FORMAT: &str = "automexia-wsl-after-close-v1";
const AFTER_CLOSE_FILE: &str = "wsl-after-close-v1";
const AFTER_CLOSE_LIMIT: usize = 64;
/// A use this recent picks the distribution to warm, and an open this recent
/// lets the sign-in warm-up run.
const RECENT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// A record from a clock that was later set back still counts this long.
const CLOCK_SKEW: Duration = Duration::from_secs(24 * 60 * 60);

/// The distribution a WSL launch used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// WSL's default distribution, resolved by `wsl.exe` at launch.
    Default,
    Named(String),
}

impl Target {
    /// Classify a `wsl.exe` launch from its parsed distribution and arguments.
    /// A launch that selects a distribution by ID, or by a name Automexia would
    /// not pass back to `wsl.exe`, is not recorded.
    pub fn from_launch(arguments: &[String], distribution: Option<&str>) -> Option<Self> {
        let by_id = arguments.iter().any(|argument| {
            let argument = argument.to_ascii_lowercase();
            argument == "--distribution-id" || argument.starts_with("--distribution-id=")
        });
        match distribution {
            _ if by_id => None,
            None => Some(Self::Default),
            Some(name) => {
                valid_distribution_name(name).then(|| Self::Named(name.to_owned()))
            }
        }
    }
}

/// `cat` never receives a byte. The pipe closes at release or when its owner
/// exits for any reason, which ends it. `--cd /` keeps the anchor's working
/// directory off Windows drives, where it could hold a folder open.
fn anchor_arguments(target: &Target) -> Vec<&str> {
    let mut arguments = Vec::with_capacity(6);
    if let Target::Named(name) = target {
        arguments.extend(["--distribution", name.as_str()]);
    }
    arguments.extend(["--cd", "/", "--exec", "cat"]);
    arguments
}

/// Whether a recorded Unix time in seconds is recent. None when the text is
/// not a plain decimal time.
fn recorded_recently(seconds: &str, now: SystemTime) -> Option<bool> {
    if seconds.is_empty()
        || seconds.len() > 20
        || !seconds.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let recorded = UNIX_EPOCH.checked_add(Duration::from_secs(seconds.parse().ok()?))?;
    Some(match now.duration_since(recorded) {
        Ok(age) => age <= RECENT,
        Err(ahead) => ahead.duration() <= CLOCK_SKEW,
    })
}

fn encode_record(target: &Target, at: SystemTime) -> Option<Vec<u8>> {
    let seconds = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let name = match target {
        Target::Default => "",
        Target::Named(name) => name.as_str(),
    };
    Some(format!("{RECORD_FORMAT}\n{seconds}\n{name}\n").into_bytes())
}

/// The recorded distribution, when the record is well formed and recent.
fn recent_target(bytes: &[u8], now: SystemTime) -> Option<Target> {
    if bytes.len() > RECORD_LIMIT {
        return None;
    }
    let body = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let mut lines = body.split('\n');
    let (format, seconds, name) = (lines.next()?, lines.next()?, lines.next()?);
    if format != RECORD_FORMAT || lines.next().is_some() {
        return None;
    }
    let recent = recorded_recently(seconds, now)?;
    match name {
        _ if !recent => None,
        "" => Some(Target::Default),
        name => valid_distribution_name(name).then(|| Target::Named(name.to_owned())),
    }
}

fn encode_opened(at: SystemTime) -> Option<Vec<u8>> {
    let seconds = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{OPENED_FORMAT}\n{seconds}\n").into_bytes())
}

/// The time in an open record, when the record is well formed.
fn opened_seconds(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > OPENED_LIMIT {
        return None;
    }
    let body = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let (format, seconds) = body.split_once('\n')?;
    (format == OPENED_FORMAT).then_some(seconds)
}

/// Whether the record says Automexia opened with keep-warm on recently.
fn opened_recently(bytes: &[u8], now: SystemTime) -> bool {
    opened_seconds(bytes).and_then(|seconds| recorded_recently(seconds, now))
        == Some(true)
}

fn state_location(root: &Path, file: &str) -> (PathBuf, PathBuf) {
    let state = root.join("state");
    let path = state.join(file);
    (state, path)
}

/// False when the file could not be replaced; the previous one, if any, stays.
fn write_state(
    root: &Path,
    file: &str,
    bytes: &[u8],
    limit: usize,
    prefix: &str,
) -> bool {
    let (state, path) = state_location(root, file);
    private_fs::inspect_directory(root).is_ok()
        && private_fs::ensure_private_child_directory(&state).is_ok()
        && private_fs::atomic_write_private(&state, &path, bytes, limit, prefix).is_ok()
}

fn read_state(root: &Path, file: &str, limit: usize) -> Option<Vec<u8>> {
    let (state, path) = state_location(root, file);
    private_fs::inspect_directory(&state).ok()?;
    private_fs::read_bounded_regular(&path, limit)
        .ok()
        .flatten()
}

fn write_record(root: &Path, target: &Target) -> bool {
    encode_record(target, SystemTime::now()).is_some_and(|bytes| {
        write_state(root, RECORD_FILE, &bytes, RECORD_LIMIT, ".wsl-keep-warm-")
    })
}

fn read_recent(root: &Path) -> Option<Target> {
    recent_target(
        &read_state(root, RECORD_FILE, RECORD_LIMIT)?,
        SystemTime::now(),
    )
}

fn write_opened(root: &Path) -> bool {
    encode_opened(SystemTime::now()).is_some_and(|bytes| {
        write_state(root, OPENED_FILE, &bytes, OPENED_LIMIT, ".wsl-opened-")
    })
}

fn read_opened(root: &Path) -> bool {
    read_state(root, OPENED_FILE, OPENED_LIMIT)
        .is_some_and(|bytes| opened_recently(&bytes, SystemTime::now()))
}

/// The time after closing chosen in Settings, when the record is well formed.
fn read_after_close(root: &Path) -> Option<AfterClose> {
    let bytes = read_state(root, AFTER_CLOSE_FILE, AFTER_CLOSE_LIMIT)?;
    let body = std::str::from_utf8(&bytes).ok()?.strip_suffix('\n')?;
    let (format, choice) = body.split_once('\n')?;
    (format == AFTER_CLOSE_FORMAT).then(|| AfterClose::parse(choice))?
}

/// Save the Settings choice; None removes it, so the configuration applies.
fn write_after_close(root: &Path, choice: Option<AfterClose>) -> bool {
    let Some(choice) = choice else {
        let (state, path) = state_location(root, AFTER_CLOSE_FILE);
        return private_fs::inspect_directory(&state).is_err()
            || match std::fs::remove_file(path) {
                Ok(()) => true,
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            };
    };
    let bytes = format!("{AFTER_CLOSE_FORMAT}\n{}\n", choice.encode());
    write_state(
        root,
        AFTER_CLOSE_FILE,
        bytes.as_bytes(),
        AFTER_CLOSE_LIMIT,
        ".wsl-after-close-",
    )
}

/// How long the background warm-up holds WSL once no Automexia is open: the
/// Settings choice, else the configuration. None is until sign-out.
fn after_close_limit(root: &Path, configured: Option<u32>) -> Option<Duration> {
    read_after_close(root)
        .unwrap_or_else(|| AfterClose::from_minutes(configured))
        .minutes()
        .map(|minutes| Duration::from_secs(u64::from(minutes) * 60))
}

/// Whether the time after the last Automexia closed has run out. `closed_since`
/// keeps, from one check to the next, when none was first found.
fn closed_long_enough(
    closed_since: &mut Option<Instant>,
    open: bool,
    now: Instant,
    limit: Duration,
) -> bool {
    if open {
        *closed_since = None;
        return false;
    }
    now.saturating_duration_since(*closed_since.get_or_insert(now)) >= limit
}

/// The distribution to warm: the one used in Automexia in the last two weeks,
/// or else WSL's default distribution.
fn warm_target(root: &Path) -> Target {
    read_recent(root).unwrap_or(Target::Default)
}

/// What the background warm-up keeps warm: nothing unless keep-warm is on and
/// the person opened Automexia with keep-warm on in the last two weeks.
fn warm_up_target(root: &Path, keep_warm: bool) -> Option<Target> {
    (keep_warm && read_opened(root)).then(|| warm_target(root))
}

/// The worker and anchor owner. Only the launcher and the process-wide entry
/// points are Windows-specific, so the lifecycle is also tested on other hosts.
#[cfg(any(windows, test))]
mod service {
    use super::{
        read_after_close, warm_target, write_after_close, write_opened, write_record,
        Target,
    };
    use crate::automexia::cli_process::{retry_retirement, Lease};
    use crate::automexia::wsl_resources::after_close::AfterClose;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    };
    use std::time::{Duration, Instant};

    /// Repeated use of the same distribution rewrites its record at most hourly.
    const REFRESH: Duration = Duration::from_secs(60 * 60);

    type Launcher = Box<dyn Fn(&Target) -> io::Result<Lease> + Send + Sync>;

    /// This Windows session's background warm-up, which outlives Automexia.
    struct Background {
        /// Starts it unless it already runs. False when none runs, for example
        /// without a registered distribution or when it cannot be started.
        start: Box<dyn Fn() -> bool + Send + Sync>,
        /// Asks a running one to read the use record again.
        retarget: Box<dyn Fn() + Send + Sync>,
        /// Ends it, if it runs.
        stop: Box<dyn Fn() + Send + Sync>,
    }

    struct Shared {
        root: PathBuf,
        /// Launches an anchor owned by Automexia, when no background warm-up runs.
        launch: Launcher,
        background: Background,
        enabled: AtomicBool,
        stopping: AtomicBool,
        /// The person is stopping WSL, for example with `wsl --shutdown`. While
        /// set, no anchor and no background warm-up holds WSL running, and
        /// nothing starts one, until the next use or until keep-warm is turned
        /// back on.
        released: AtomicBool,
        prewarm: AtomicBool,
        /// This process has tried to record that Automexia opened with
        /// keep-warm on.
        opened: AtomicBool,
        /// That record was written; the background warm-up requires it.
        open_recorded: AtomicBool,
        /// The latest use. A full worker queue already holds a wake that reads it.
        used: Mutex<Option<Target>>,
        anchor: Mutex<Anchor>,
        /// The time after closing chosen in Settings. Locked only to copy it,
        /// never across a file operation.
        after_close: Mutex<Saved>,
        /// `[wsl] keep-warm-after-close-minutes`; `u64::MAX` when unset.
        configured_after_close: AtomicU64,
        /// The background warm-up must read the time after closing again.
        settings_changed: AtomicBool,
    }

    /// A Settings choice and whether it has been read or still has to be saved.
    #[derive(Clone, Copy, Default)]
    struct Saved {
        choice: Option<AfterClose>,
        read: bool,
        unsaved: bool,
    }

    impl Shared {
        fn new(
            root: PathBuf,
            enabled: bool,
            launch: Launcher,
            background: Background,
        ) -> Self {
            Self {
                root,
                launch,
                background,
                enabled: AtomicBool::new(enabled),
                stopping: AtomicBool::new(false),
                released: AtomicBool::new(false),
                prewarm: AtomicBool::new(true),
                opened: AtomicBool::new(false),
                open_recorded: AtomicBool::new(false),
                used: Mutex::new(None),
                anchor: Mutex::new(Anchor::default()),
                after_close: Mutex::new(Saved::default()),
                configured_after_close: AtomicU64::new(u64::MAX),
                settings_changed: AtomicBool::new(false),
            }
        }

        fn after_close(&self) -> Option<AfterClose> {
            self.after_close.lock().ok().and_then(|saved| saved.choice)
        }

        /// Keep a Settings choice; the worker saves it.
        fn choose_after_close(&self, choice: Option<AfterClose>) {
            if let Ok(mut saved) = self.after_close.lock() {
                *saved = Saved {
                    choice,
                    read: true,
                    unsaved: true,
                };
            }
        }

        /// Notes the configured time; true when it changed and the worker must
        /// run.
        fn set_configured_after_close(&self, minutes: Option<u32>) -> bool {
            let value = minutes.map_or(u64::MAX, u64::from);
            let changed =
                self.configured_after_close.swap(value, Ordering::AcqRel) != value;
            if changed {
                self.settings_changed.store(true, Ordering::Release);
            }
            changed
        }

        /// Reads the saved choice once and saves a new one, then asks the
        /// background warm-up to follow a change. Only the worker calls it.
        fn sync_after_close(&self) {
            let Ok(saved) = self.after_close.lock().map(|mut saved| {
                let before = *saved;
                saved.unsaved = false;
                before
            }) else {
                return;
            };
            if saved.unsaved {
                if !write_after_close(&self.root, saved.choice) {
                    tracing::debug!(
                        "WSL keep-warm could not save the time after closing"
                    );
                }
                self.settings_changed.store(true, Ordering::Release);
            } else if !saved.read {
                let choice = read_after_close(&self.root);
                if let Ok(mut now) = self.after_close.lock() {
                    // A choice made meanwhile wins.
                    if !now.read {
                        now.choice = choice;
                        now.read = true;
                    }
                }
            }
            if self.settings_changed.swap(false, Ordering::AcqRel) {
                (self.background.retarget)();
            }
        }

        fn active(&self) -> bool {
            self.enabled.load(Ordering::Acquire) && !self.stopping.load(Ordering::Acquire)
        }

        /// WSL is about to be stopped on purpose. The worker lets go of every
        /// process that keeps it running, so none of them is still among the
        /// clients WSL tears down, and starts none until the next use.
        fn release_for_stop(&self) {
            self.released.store(true, Ordering::Release);
        }

        /// Applies the setting; true when it changed and the worker must run.
        fn set_enabled(&self, enabled: bool) -> bool {
            if self.enabled.swap(enabled, Ordering::AcqRel) == enabled {
                return false;
            }
            if enabled {
                // Turning keep-warm on warms WSL as opening Automexia does, even
                // after a stop.
                self.released.store(false, Ordering::Release);
                self.prewarm.store(true, Ordering::Release);
            }
            true
        }

        /// A use of WSL in Automexia: false when keep-warm is off or Automexia
        /// is closing. A use after a stop warms WSL again, because WSL is
        /// running once more.
        fn record_use(&self, target: Target) -> bool {
            if !self.active() {
                return false;
            }
            self.released.store(false, Ordering::Release);
            if let Ok(mut used) = self.used.lock() {
                *used = Some(target);
            }
            true
        }
    }

    /// The only owner of Automexia's own anchor process, which keeps WSL warm
    /// while Automexia runs when no background warm-up can.
    #[derive(Default)]
    struct Anchor {
        lease: Option<(Target, Lease)>,
        /// An unconfirmed retirement keeps its exact owner and blocks replacement.
        retiring: Option<io::Error>,
        recorded: Option<(Target, Instant)>,
    }

    impl Anchor {
        fn ensure(&mut self, target: Target, launch: &Launcher) {
            if self.lease.as_ref().is_some_and(|(current, lease)| {
                *current == target && matches!(lease.running(), Ok(true))
            }) {
                return;
            }
            // One anchor at a time: another distribution replaces it.
            if !self.release() {
                return;
            }
            match launch(&target) {
                Ok(lease) => self.lease = Some((target, lease)),
                Err(_) => tracing::debug!("WSL keep-warm did not start"),
            }
        }

        /// True once no owned anchor process remains unconfirmed.
        fn release(&mut self) -> bool {
            if let Some(error) = &self.retiring {
                if !matches!(retry_retirement(error), Ok(true)) {
                    return false;
                }
                self.retiring = None;
            }
            if let Some((_, lease)) = self.lease.take() {
                if let Err(error) = lease.release() {
                    self.retiring = Some(error);
                    return false;
                }
            }
            true
        }

        fn record(&mut self, root: &Path, target: &Target) {
            if self.recorded.as_ref().is_some_and(|(recorded, at)| {
                recorded == target && at.elapsed() < REFRESH
            }) {
                return;
            }
            if !write_record(root, target) {
                tracing::debug!("WSL keep-warm could not save its use record");
            }
            // Failed writes are rate-limited like successful ones.
            self.recorded = Some((target.clone(), Instant::now()));
        }
    }

    fn run(shared: &Shared) {
        let Ok(mut anchor) = shared.anchor.lock() else {
            return;
        };
        shared.sync_after_close();
        let used = shared.used.lock().ok().and_then(|mut used| used.take());
        if shared.stopping.load(Ordering::Acquire) {
            // The background warm-up outlives Automexia, so its next start
            // finds WSL running.
            anchor.release();
            return;
        }
        if !shared.enabled.load(Ordering::Acquire) {
            // Nothing is recorded while keep-warm is off, and the background
            // warm-up stops keeping WSL running too.
            anchor.release();
            (shared.background.stop)();
            return;
        }
        if shared.released.load(Ordering::Acquire) {
            // The person is stopping WSL. A use that raced with that is still
            // recorded, so the next start warms the right distribution, but
            // nothing launches and the background warm-up ends too: none of
            // Automexia's processes is then among the clients WSL stops, and a
            // stopped WSL does not get warmed again on its own.
            if let Some(target) = used {
                anchor.record(&shared.root, &target);
            }
            anchor.release();
            (shared.background.stop)();
            return;
        }
        // Before the background warm-up starts: it runs only after a recent
        // open with keep-warm on.
        if !shared.opened.swap(true, Ordering::AcqRel) {
            if write_opened(&shared.root) {
                shared.open_recorded.store(true, Ordering::Release);
            } else {
                tracing::debug!("WSL keep-warm could not save when Automexia opened");
            }
        }
        let target = match used {
            Some(target) => {
                shared.prewarm.store(false, Ordering::Release);
                anchor.record(&shared.root, &target);
                target
            }
            // At once: the background warm-up runs at low priority, and
            // Automexia's own anchor is only a process launch on this worker.
            None if shared.prewarm.swap(false, Ordering::AcqRel) => {
                warm_target(&shared.root)
            }
            // An anchor that exited, for example after `wsl --shutdown`,
            // restarts only on the next use.
            None => return,
        };
        if shared.open_recorded.load(Ordering::Acquire) && (shared.background.start)() {
            // It reads the use record, so it follows this use too. One anchor
            // per distribution: Automexia's own is no longer needed.
            (shared.background.retarget)();
            anchor.release();
            return;
        }
        anchor.ensure(target, &shared.launch);
    }

    #[cfg(windows)]
    pub use process::{
        after_close_choice, choose_after_close, finish_shutdown, note_used,
        release_for_stop, request_shutdown, set_configured_after_close, set_enabled,
        start,
    };

    #[cfg(windows)]
    pub(super) mod process {
        use super::super::{anchor_arguments, background, Target};
        use super::{run, Background, Shared};
        use crate::automexia::cli_process::Lease;
        use crate::automexia::wsl_resources::after_close::AfterClose;
        use automexia_extension_runtime::BoundedWorker;
        use std::io;
        use std::path::{Path, PathBuf};
        use std::process::Command;
        use std::sync::{atomic::Ordering, Arc, OnceLock};
        use std::time::Duration;

        pub(in crate::automexia::wsl::keep_warm) fn launch_wsl(
            program: Option<&Path>,
            target: &Target,
        ) -> io::Result<Lease> {
            let program = program.ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "the WSL launcher is unavailable")
            })?;
            // Without a registered distribution, `wsl.exe` explains or offers
            // installation instead of starting Linux. Keep-warm never prompts.
            if !crate::automexia::wsl::default_distribution_registered() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "WSL has no registered distribution",
                ));
            }
            let mut command = Command::new(program);
            command.args(anchor_arguments(target));
            Lease::spawn(command)
        }

        struct Service {
            worker: BoundedWorker<()>,
            shared: Arc<Shared>,
            /// While held, the background warm-up sees an Automexia open.
            _open: Option<std::os::windows::io::OwnedHandle>,
        }

        static SERVICE: OnceLock<Service> = OnceLock::new();

        fn wake(service: &Service) {
            // A full queue already holds a wake that reads the latest state.
            let _ = service.worker.try_submit(());
        }

        /// Start once per process with the configuration root and the system
        /// `wsl.exe`. Every other call is a no-op until then, so tests and
        /// command-line tools that never start the service never launch WSL.
        pub fn start(root: PathBuf, program: Option<PathBuf>, enabled: bool) {
            let service = SERVICE.get_or_init(|| {
                let shared = Arc::new(Shared::new(
                    root,
                    enabled,
                    Box::new(move |target: &Target| {
                        launch_wsl(program.as_deref(), target)
                    }),
                    Background {
                        // Without a registered distribution nothing could
                        // warm, so no process starts.
                        start: Box::new(|| {
                            crate::automexia::wsl::default_distribution_registered()
                                && background::start()
                        }),
                        retarget: Box::new(background::retarget),
                        stop: Box::new(background::stop),
                    },
                ));
                let owner = Arc::clone(&shared);
                Service {
                    worker: BoundedWorker::new("wsl-keep-warm", 1, move |()| run(&owner)),
                    shared,
                    // Before the worker can start the warm-up.
                    _open: background::presence(),
                }
            });
            // Off, the worker still ends this session's background warm-up.
            wake(service);
        }

        /// Cheap enough to call on every loop turn; it wakes the worker only
        /// when the setting changes.
        pub fn set_enabled(enabled: bool) {
            if let Some(service) = SERVICE.get() {
                if service.shared.set_enabled(enabled) {
                    wake(service);
                }
            }
        }

        /// The time after closing chosen in Settings, if any.
        pub fn after_close_choice() -> Option<AfterClose> {
            SERVICE.get()?.shared.after_close()
        }

        /// Keep a Settings choice, or drop it with None so that the
        /// configuration applies. The worker saves it.
        pub fn choose_after_close(choice: Option<AfterClose>) {
            if let Some(service) = SERVICE.get() {
                service.shared.choose_after_close(choice);
                wake(service);
            }
        }

        /// Cheap enough to call on every loop turn, like [`set_enabled`].
        pub fn set_configured_after_close(minutes: Option<u32>) {
            if let Some(service) = SERVICE.get() {
                if service.shared.set_configured_after_close(minutes) {
                    wake(service);
                }
            }
        }

        pub fn note_used(target: Target) {
            let Some(service) = SERVICE.get() else {
                return;
            };
            if service.shared.record_use(target) {
                wake(service);
            }
        }

        /// A `wsl --shutdown` is about to run in a pane. Lets go of Automexia's
        /// anchor and of the background warm-up now, off the caller's thread,
        /// so they are not among the processes WSL has to stop. Nothing warms
        /// WSL again until its next use in Automexia, or until keep-warm is
        /// turned off and on: a stopped WSL stays stopped.
        pub fn release_for_stop() {
            if let Some(service) = SERVICE.get() {
                service.shared.release_for_stop();
                wake(service);
            }
        }

        pub fn request_shutdown() {
            if let Some(service) = SERVICE.get() {
                service.shared.stopping.store(true, Ordering::Release);
                service.worker.request_shutdown();
            }
        }

        /// Wait for a running step, then retire Automexia's own anchor within
        /// its bounded cleanup. A step that is still running keeps its anchor;
        /// the pipe it reads closes when this process exits, which ends it.
        /// The background warm-up keeps running.
        pub fn finish_shutdown() -> bool {
            let Some(service) = SERVICE.get() else {
                return true;
            };
            let joined = service.worker.shutdown_timeout(Duration::from_secs(2));
            let released = service
                .shared
                .anchor
                .try_lock()
                .is_ok_and(|mut anchor| anchor.release());
            joined && released
        }

        #[cfg(test)]
        #[test]
        fn calls_before_start_never_launch_wsl() {
            // Tests never start the process-wide service.
            set_enabled(true);
            set_configured_after_close(Some(5));
            choose_after_close(Some(AfterClose::UntilSignOut));
            assert_eq!(after_close_choice(), None);
            note_used(Target::Default);
            release_for_stop();
            request_shutdown();
            assert!(finish_shutdown());
            assert!(SERVICE.get().is_none());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::super::{read_after_close, read_opened, read_recent};
        use super::*;
        use std::process::Command;
        use std::sync::{atomic::AtomicUsize, Arc};

        /// Programs that read stdin until EOF, like the `cat` anchor inside WSL,
        /// or that exit at once, as the anchor does after `wsl --shutdown`.
        #[derive(Clone, Copy)]
        enum Program {
            WaitsForEof,
            ExitsAtOnce,
        }

        fn command(program: Program) -> Command {
            let name = match program {
                Program::WaitsForEof => "sort",
                Program::ExitsAtOnce => "whoami",
            };
            if cfg!(windows) {
                // Never a same-named tool found earlier on PATH.
                Command::new(
                    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                        .join("System32")
                        .join(format!("{name}.exe")),
                )
            } else {
                Command::new(name)
            }
        }

        /// What the worker launched itself, and what it asked of the
        /// background warm-up.
        #[derive(Clone, Default)]
        struct Log {
            launched: Arc<Mutex<Vec<Target>>>,
            /// Whether a background warm-up can run, as `Background::start`
            /// reports it.
            background: Arc<AtomicBool>,
            /// The opened record existed at every background start.
            opened_first: Arc<AtomicBool>,
            background_starts: Arc<AtomicUsize>,
            retargets: Arc<AtomicUsize>,
            background_stops: Arc<AtomicUsize>,
        }

        impl Log {
            fn with_background() -> Self {
                let log = Self::default();
                log.background.store(true, Ordering::Release);
                log.opened_first.store(true, Ordering::Release);
                log
            }

            fn launched(&self) -> Vec<Target> {
                self.launched.lock().unwrap().clone()
            }

            fn count(counter: &AtomicUsize) -> usize {
                counter.load(Ordering::Acquire)
            }
        }

        fn shared_at(root: &Path, enabled: bool, program: Program, log: &Log) -> Shared {
            let launched = Arc::clone(&log.launched);
            let (available, opened_first) =
                (Arc::clone(&log.background), Arc::clone(&log.opened_first));
            let (starts, retargets, stops) = (
                Arc::clone(&log.background_starts),
                Arc::clone(&log.retargets),
                Arc::clone(&log.background_stops),
            );
            let state = root.to_owned();
            Shared::new(
                root.to_owned(),
                enabled,
                Box::new(move |target: &Target| {
                    launched.lock().unwrap().push(target.clone());
                    Lease::spawn(command(program))
                }),
                Background {
                    start: Box::new(move || {
                        starts.fetch_add(1, Ordering::AcqRel);
                        if !read_opened(&state) {
                            opened_first.store(false, Ordering::Release);
                        }
                        available.load(Ordering::Acquire)
                    }),
                    retarget: Box::new(move || {
                        retargets.fetch_add(1, Ordering::AcqRel);
                    }),
                    stop: Box::new(move || {
                        stops.fetch_add(1, Ordering::AcqRel);
                    }),
                },
            )
        }

        fn fixture(program: Program) -> (tempfile::TempDir, Log, Shared) {
            let root = tempfile::tempdir().unwrap();
            let log = Log::default();
            let shared = shared_at(root.path(), true, program, &log);
            (root, log, shared)
        }

        fn warm(shared: &Shared) -> Option<Target> {
            let anchor = shared.anchor.lock().unwrap();
            anchor
                .lease
                .as_ref()
                .filter(|(_, lease)| lease.running().unwrap())
                .map(|(target, _)| target.clone())
        }

        fn idle(shared: &Shared) -> bool {
            shared.anchor.lock().unwrap().lease.is_none()
        }

        fn use_wsl(shared: &Shared, target: Target) {
            *shared.used.lock().unwrap() = Some(target);
            run(shared);
        }

        fn stop(shared: &Shared) {
            shared.stopping.store(true, Ordering::Release);
            run(shared);
            assert!(idle(shared));
        }

        #[test]
        fn opening_starts_the_background_warm_up_at_once_and_closing_keeps_it() {
            let root = tempfile::tempdir().unwrap();
            let log = Log::with_background();
            let shared = shared_at(root.path(), true, Program::WaitsForEof, &log);
            // The first step starts it, after recording the open it requires,
            // and Automexia launches no anchor of its own.
            run(&shared);
            assert_eq!(Log::count(&log.background_starts), 1);
            assert!(log.opened_first.load(Ordering::Acquire));
            assert!(read_opened(root.path()));
            assert!(idle(&shared));
            assert!(log.launched().is_empty());

            // A use is recorded first, so the background warm-up follows it.
            let named = Target::Named("Fixture-1.0".into());
            use_wsl(&shared, named.clone());
            assert_eq!(read_recent(root.path()), Some(named));
            assert_eq!(Log::count(&log.retargets), 2);
            assert!(idle(&shared));
            assert!(log.launched().is_empty());

            // Closing Automexia leaves it running for the next start.
            stop(&shared);
            assert_eq!(Log::count(&log.background_stops), 0);
        }

        #[test]
        fn a_time_after_closing_is_saved_by_the_worker_and_passed_on() {
            let root = tempfile::tempdir().unwrap();
            let log = Log::with_background();
            let shared = shared_at(root.path(), true, Program::WaitsForEof, &log);
            run(&shared);
            assert_eq!(shared.after_close(), None);
            let mut retargets = Log::count(&log.retargets);
            let mut passed_on = |shared: &Shared| {
                run(shared);
                retargets += 1;
                assert_eq!(Log::count(&log.retargets), retargets);
            };

            // Known at once, then written and passed on by the worker.
            let choice = AfterClose::Minutes(15);
            shared.choose_after_close(Some(choice));
            assert_eq!(shared.after_close(), Some(choice));
            assert_eq!(read_after_close(root.path()), None);
            passed_on(&shared);
            assert_eq!(read_after_close(root.path()), Some(choice));

            // So is a change in config.toml, once.
            assert!(shared.set_configured_after_close(Some(5)));
            assert!(!shared.set_configured_after_close(Some(5)));
            passed_on(&shared);

            // The next start reads the choice, and can remove it.
            let next = shared_at(root.path(), true, Program::WaitsForEof, &log);
            run(&next);
            assert_eq!(next.after_close(), Some(choice));
            next.choose_after_close(None);
            run(&next);
            assert_eq!(next.after_close(), None);
            assert_eq!(read_after_close(root.path()), None);
        }

        #[test]
        fn an_unrecorded_open_keeps_wsl_warm_in_automexia_instead() {
            // The background warm-up would exit without the open record, so
            // Automexia does not rely on it when the record cannot be written.
            let root = tempfile::tempdir().unwrap();
            let unwritable = root.path().join("missing");
            let log = Log::with_background();
            let shared = shared_at(&unwritable, true, Program::WaitsForEof, &log);
            run(&shared);
            assert_eq!(Log::count(&log.background_starts), 0);
            assert_eq!(warm(&shared), Some(Target::Default));
            stop(&shared);
        }

        #[test]
        fn without_a_background_warm_up_automexia_keeps_wsl_warm_itself() {
            let (root, log, shared) = fixture(Program::WaitsForEof);
            // A first start, with no use on record, warms WSL's default
            // distribution and records that Automexia opened.
            assert!(!read_opened(root.path()));
            run(&shared);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(log.launched(), [Target::Default]);
            assert!(read_opened(root.path()));

            let named = Target::Named("Fixture-1.0".into());
            use_wsl(&shared, named.clone());
            use_wsl(&shared, named.clone());
            assert_eq!(warm(&shared), Some(named.clone()));
            // Another distribution replaces the anchor instead of adding one.
            assert_eq!(log.launched(), [Target::Default, named.clone()]);
            assert_eq!(read_recent(root.path()), Some(named.clone()));

            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(read_recent(root.path()), Some(Target::Default));
            use_wsl(&shared, named.clone());
            assert_eq!(log.launched().len(), 4);
            assert_eq!(Log::count(&log.retargets), 0);
            stop(&shared);
            assert_eq!(Log::count(&log.background_stops), 0);

            // The next start warms the distribution used last.
            let next_log = Log::default();
            let next = shared_at(root.path(), true, Program::WaitsForEof, &next_log);
            run(&next);
            assert_eq!(warm(&next), Some(named.clone()));
            assert_eq!(next_log.launched(), [named]);
            stop(&next);
        }

        #[test]
        fn a_background_warm_up_replaces_automexias_own_anchor() {
            let (_root, log, shared) = fixture(Program::WaitsForEof);
            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));
            // Once one runs, for example after a later sign-in, the next use
            // hands WSL to it instead of keeping a second anchor.
            log.background.store(true, Ordering::Release);
            use_wsl(&shared, Target::Default);
            assert!(idle(&shared));
            assert_eq!(log.launched().len(), 1);
            assert_eq!(Log::count(&log.retargets), 1);
        }

        #[test]
        fn turning_keep_warm_off_stops_every_warm_up_and_records_nothing() {
            let (root, log, shared) = fixture(Program::WaitsForEof);
            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));

            shared.enabled.store(false, Ordering::Release);
            run(&shared);
            assert!(idle(&shared));
            assert_eq!(Log::count(&log.background_stops), 1);
            std::fs::remove_file(
                root.path().join("state").join(super::super::RECORD_FILE),
            )
            .unwrap();
            use_wsl(&shared, Target::Named("Fixture".into()));
            assert!(idle(&shared));
            assert_eq!(read_recent(root.path()), None);
            assert_eq!(log.launched().len(), 1);

            // A start with keep-warm off records and starts nothing, and still
            // ends this session's background warm-up.
            let fresh = tempfile::tempdir().unwrap();
            let disabled_log = Log::with_background();
            let disabled =
                shared_at(fresh.path(), false, Program::WaitsForEof, &disabled_log);
            run(&disabled);
            assert!(disabled_log.launched().is_empty());
            assert_eq!(Log::count(&disabled_log.background_starts), 0);
            assert_eq!(Log::count(&disabled_log.background_stops), 1);
            assert!(!read_opened(fresh.path()));
            assert!(disabled.prewarm.load(Ordering::Acquire));

            // Turning it on warms WSL as opening Automexia does.
            disabled.enabled.store(true, Ordering::Release);
            run(&disabled);
            assert_eq!(Log::count(&disabled_log.background_starts), 1);
            assert!(disabled_log.opened_first.load(Ordering::Acquire));
            assert!(read_opened(fresh.path()));
            stop(&disabled);
        }

        #[test]
        fn a_stop_releases_the_anchor_and_only_a_later_use_warms_again() {
            let (_root, log, shared) = fixture(Program::WaitsForEof);
            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));

            shared.release_for_stop();
            run(&shared);
            assert!(idle(&shared));
            assert_eq!(Log::count(&log.background_stops), 1);

            // However often the worker wakes, nothing starts WSL on its own.
            run(&shared);
            run(&shared);
            assert!(idle(&shared));
            assert_eq!(log.launched(), [Target::Default]);
            assert_eq!(Log::count(&log.background_starts), 1);

            // WSL is running again because it was used.
            assert!(shared.record_use(Target::Default));
            run(&shared);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(log.launched(), [Target::Default, Target::Default]);
        }

        #[test]
        fn a_stop_ends_the_background_warm_up_and_a_later_use_starts_it_again() {
            let root = tempfile::tempdir().unwrap();
            let log = Log::with_background();
            let shared = shared_at(root.path(), true, Program::WaitsForEof, &log);
            run(&shared);
            assert_eq!(Log::count(&log.background_starts), 1);
            assert_eq!(Log::count(&log.background_stops), 0);

            shared.release_for_stop();
            run(&shared);
            assert_eq!(Log::count(&log.background_stops), 1);
            run(&shared);
            assert_eq!(Log::count(&log.background_starts), 1);
            assert!(log.launched().is_empty());
            assert!(idle(&shared));

            let named = Target::Named("Fixture-1.0".into());
            assert!(shared.record_use(named.clone()));
            run(&shared);
            assert_eq!(Log::count(&log.background_starts), 2);
            assert_eq!(read_recent(root.path()), Some(named));
            assert!(log.launched().is_empty());
            let stops = Log::count(&log.background_stops);
            stop(&shared);
            // Closing Automexia still leaves the background warm-up running.
            assert_eq!(Log::count(&log.background_stops), stops);
        }

        #[test]
        fn a_use_that_races_with_a_stop_is_recorded_but_launches_nothing() {
            let (root, log, shared) = fixture(Program::WaitsForEof);
            let named = Target::Named("Fixture-1.0".into());
            assert!(shared.record_use(named.clone()));
            shared.release_for_stop();
            run(&shared);
            assert!(idle(&shared));
            assert!(log.launched().is_empty());
            assert_eq!(Log::count(&log.background_starts), 0);
            assert_eq!(Log::count(&log.background_stops), 1);
            assert_eq!(read_recent(root.path()), Some(named));
        }

        #[test]
        fn turning_keep_warm_off_and_on_warms_again_after_a_stop() {
            let (_root, log, shared) = fixture(Program::WaitsForEof);
            use_wsl(&shared, Target::Default);
            shared.release_for_stop();
            run(&shared);
            assert!(idle(&shared));

            assert!(
                !shared.set_enabled(true),
                "no change must not wake the worker"
            );
            assert!(shared.set_enabled(false));
            run(&shared);
            assert!(idle(&shared));
            // Off records and starts nothing, and a use is refused.
            assert!(!shared.record_use(Target::Default));

            assert!(shared.set_enabled(true));
            run(&shared);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(log.launched().len(), 2);
        }

        #[test]
        fn a_stop_while_keep_warm_is_off_or_closing_changes_nothing_else() {
            let (_root, log, shared) = fixture(Program::WaitsForEof);
            shared.enabled.store(false, Ordering::Release);
            shared.release_for_stop();
            run(&shared);
            assert!(idle(&shared));
            assert!(log.launched().is_empty());
            // The off path ended the background warm-up exactly as before.
            assert_eq!(Log::count(&log.background_stops), 1);

            let log = Log::with_background();
            let root = tempfile::tempdir().unwrap();
            let closing = shared_at(root.path(), true, Program::WaitsForEof, &log);
            closing.release_for_stop();
            stop(&closing);
            // Closing Automexia leaves the background warm-up to its own end.
            assert_eq!(Log::count(&log.background_stops), 0);
        }

        #[test]
        fn an_exited_anchor_restarts_only_on_the_next_use() {
            let (_root, log, shared) = fixture(Program::ExitsAtOnce);
            use_wsl(&shared, Target::Default);
            let deadline = Instant::now() + Duration::from_secs(10);
            while shared
                .anchor
                .lock()
                .unwrap()
                .lease
                .as_ref()
                .is_some_and(|(_, lease)| lease.running().unwrap())
            {
                assert!(Instant::now() < deadline, "fixture did not exit");
                std::thread::sleep(Duration::from_millis(10));
            }
            run(&shared);
            assert_eq!(log.launched().len(), 1);
            use_wsl(&shared, Target::Default);
            assert_eq!(log.launched().len(), 2);
            // Likewise, a background warm-up that ended, for example after
            // `wsl --shutdown`, is asked to start again only by a use.
            assert_eq!(Log::count(&log.background_starts), 2);
            stop(&shared);
        }

        #[test]
        fn a_failed_launch_leaves_no_anchor_and_retries_on_the_next_use() {
            let root = tempfile::tempdir().unwrap();
            let attempts = Arc::new(Mutex::new(0));
            let counter = Arc::clone(&attempts);
            let shared = Shared::new(
                root.path().to_owned(),
                true,
                Box::new(move |_: &Target| -> io::Result<Lease> {
                    *counter.lock().unwrap() += 1;
                    Err(io::Error::new(io::ErrorKind::NotFound, "fixture"))
                }),
                Background {
                    start: Box::new(|| false),
                    retarget: Box::new(|| {}),
                    stop: Box::new(|| {}),
                },
            );
            use_wsl(&shared, Target::Default);
            use_wsl(&shared, Target::Default);
            assert!(idle(&shared));
            assert_eq!(*attempts.lock().unwrap(), 2);
            // The use is still recorded for the next start.
            assert_eq!(read_recent(root.path()), Some(Target::Default));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn launches_select_the_default_or_a_valid_named_distribution() {
        assert_eq!(Target::from_launch(&[], None), Some(Target::Default));
        assert_eq!(
            Target::from_launch(&arguments(&["-d", "Fixture-1.0"]), Some("Fixture-1.0")),
            Some(Target::Named("Fixture-1.0".into()))
        );
        let long = "x".repeat(97);
        for name in ["", "-flag", "two words", "semi;colon", long.as_str()] {
            assert_eq!(Target::from_launch(&[], Some(name)), None, "{name}");
        }
        for selector in [
            &["--distribution-id", "{0}"][..],
            &["--Distribution-ID={0}"][..],
        ] {
            assert_eq!(Target::from_launch(&arguments(selector), None), None);
        }
    }

    #[test]
    fn anchor_is_one_exact_argument_vector_without_a_shell() {
        assert_eq!(
            anchor_arguments(&Target::Default),
            ["--cd", "/", "--exec", "cat"]
        );
        assert_eq!(
            anchor_arguments(&Target::Named("Fixture".into())),
            ["--distribution", "Fixture", "--cd", "/", "--exec", "cat"]
        );
    }

    #[test]
    fn records_are_versioned_bounded_and_expire() {
        let now = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let named = Target::Named("Fixture".into());
        for target in [Target::Default, named.clone()] {
            let record = encode_record(&target, now).unwrap();
            assert_eq!(recent_target(&record, now), Some(target.clone()));
            assert_eq!(recent_target(&record, now + RECENT), Some(target.clone()));
            assert_eq!(
                recent_target(&record, now + RECENT + Duration::from_secs(1)),
                None
            );
            assert_eq!(
                recent_target(&record, now - CLOCK_SKEW),
                Some(target.clone())
            );
            assert_eq!(
                recent_target(&record, now - CLOCK_SKEW - Duration::from_secs(1)),
                None
            );
        }
        assert_eq!(
            encode_record(&named, now).unwrap(),
            b"automexia-wsl-keep-warm-v1\n2000000000\nFixture\n"
        );
        for malformed in [
            &b"automexia-wsl-keep-warm-v2\n2000000000\nFixture\n"[..],
            b"automexia-wsl-keep-warm-v1\n2000000000\nFixture",
            b"automexia-wsl-keep-warm-v1\n2000000000\nFixture\nextra\n",
            b"automexia-wsl-keep-warm-v1\r\n2000000000\r\nFixture\r\n",
            b"automexia-wsl-keep-warm-v1\n+2000000000\nFixture\n",
            b"automexia-wsl-keep-warm-v1\n\nFixture\n",
            b"automexia-wsl-keep-warm-v1\n99999999999999999999\nFixture\n",
            b"automexia-wsl-keep-warm-v1\n2000000000\nbad name\n",
            b"automexia-wsl-keep-warm-v1\n2000000000\n\xff\n",
        ] {
            assert_eq!(recent_target(malformed, now), None, "{malformed:?}");
        }
        let mut oversized = encode_record(&named, now).unwrap();
        oversized.resize(RECORD_LIMIT + 1, b'\n');
        assert_eq!(recent_target(&oversized, now), None);
    }

    #[test]
    fn open_records_are_versioned_bounded_and_expire() {
        let now = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let record = encode_opened(now).unwrap();
        assert_eq!(record, b"automexia-wsl-opened-v1\n2000000000\n");
        assert!(opened_recently(&record, now));
        assert!(opened_recently(&record, now + RECENT));
        assert!(!opened_recently(
            &record,
            now + RECENT + Duration::from_secs(1)
        ));
        assert!(opened_recently(&record, now - CLOCK_SKEW));
        assert!(!opened_recently(
            &record,
            now - CLOCK_SKEW - Duration::from_secs(1)
        ));
        for malformed in [
            &b"automexia-wsl-opened-v2\n2000000000\n"[..],
            b"automexia-wsl-opened-v1\n2000000000",
            b"automexia-wsl-opened-v1\n2000000000\nextra\n",
            b"automexia-wsl-opened-v1\r\n2000000000\r\n",
            b"automexia-wsl-opened-v1\n-2000000000\n",
            b"automexia-wsl-opened-v1\n\n",
            b"automexia-wsl-keep-warm-v1\n2000000000\n\n",
        ] {
            assert!(!opened_recently(malformed, now), "{malformed:?}");
        }
        let mut oversized = record;
        oversized.resize(OPENED_LIMIT + 1, b'\n');
        assert!(!opened_recently(&oversized, now));
    }

    #[test]
    fn the_records_are_private_state_outside_configuration() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(read_recent(root.path()), None);
        let named = Target::Named("Fixture".into());
        assert!(write_record(root.path(), &named));
        assert_eq!(read_recent(root.path()), Some(named));
        let (state, record) = state_location(root.path(), RECORD_FILE);
        assert_eq!(record, root.path().join("state").join(RECORD_FILE));
        private_fs::inspect_private_file(&record).unwrap();
        std::fs::write(&record, vec![b'x'; RECORD_LIMIT + 1]).unwrap();
        assert_eq!(read_recent(root.path()), None);
        assert!(!write_record(&state.join("missing"), &Target::Default));

        assert!(!read_opened(root.path()));
        assert!(write_opened(root.path()));
        assert!(read_opened(root.path()));
        let (_, opened) = state_location(root.path(), OPENED_FILE);
        assert_eq!(opened, root.path().join("state").join(OPENED_FILE));
        private_fs::inspect_private_file(&opened).unwrap();
        assert!(!write_opened(&state.join("missing")));
    }

    #[test]
    fn the_background_warm_up_runs_only_after_a_recent_open_with_keep_warm_on() {
        let root = tempfile::tempdir().unwrap();
        // Never opened: another Windows user, or Automexia not run yet.
        assert_eq!(warm_up_target(root.path(), true), None);

        assert!(write_opened(root.path()));
        assert_eq!(warm_up_target(root.path(), true), Some(Target::Default));
        assert_eq!(warm_up_target(root.path(), false), None);
        let named = Target::Named("Fixture".into());
        assert!(write_record(root.path(), &named));
        assert_eq!(warm_up_target(root.path(), true), Some(named));

        // Automexia not opened for more than two weeks.
        let stale =
            encode_opened(SystemTime::now() - RECENT - Duration::from_secs(60)).unwrap();
        let (_, opened) = state_location(root.path(), OPENED_FILE);
        std::fs::write(&opened, stale).unwrap();
        assert_eq!(warm_up_target(root.path(), true), None);
    }

    #[test]
    fn the_time_after_closing_runs_only_while_no_automexia_is_open() {
        let limit = Duration::from_secs(15 * 60);
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let mut closed = None;
        assert!(!closed_long_enough(&mut closed, true, at(0), limit));
        assert!(!closed_long_enough(&mut closed, false, at(1), limit));
        assert!(!closed_long_enough(&mut closed, false, at(15), limit));
        // Opening starts the time over.
        assert!(!closed_long_enough(&mut closed, true, at(16), limit));
        assert!(!closed_long_enough(&mut closed, false, at(17), limit));
        assert!(!closed_long_enough(&mut closed, false, at(31), limit));
        assert!(closed_long_enough(&mut closed, false, at(32), limit));
        // Stop on close: at the first check that finds none open.
        assert!(closed_long_enough(&mut None, false, at(0), Duration::ZERO));
    }

    #[test]
    fn the_settings_choice_wins_over_the_configured_time() {
        let root = tempfile::tempdir().unwrap();
        let limit = |configured| after_close_limit(root.path(), configured);
        let minutes = |minutes: u64| Some(Duration::from_secs(minutes * 60));
        assert_eq!(limit(None), None);
        assert_eq!(limit(Some(2)), minutes(2));

        assert!(write_after_close(
            root.path(),
            Some(AfterClose::UntilSignOut)
        ));
        assert_eq!(limit(Some(2)), None);
        assert!(write_after_close(
            root.path(),
            Some(AfterClose::Minutes(60))
        ));
        assert_eq!(limit(Some(2)), minutes(60));
        let (_, record) = state_location(root.path(), AFTER_CLOSE_FILE);
        private_fs::inspect_private_file(&record).unwrap();

        // A damaged record is ignored, and removing the choice twice is fine.
        std::fs::write(&record, format!("{AFTER_CLOSE_FORMAT}\nsoon\n")).unwrap();
        assert_eq!(limit(Some(2)), minutes(2));
        assert!(write_after_close(root.path(), None));
        assert!(!record.exists());
        assert!(write_after_close(root.path(), None));
    }
}
